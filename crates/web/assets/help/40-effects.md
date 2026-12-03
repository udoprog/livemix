id: effects
title: Effects
kind: reference
version: 0.0.0

A strip's effects chain processes its signal in order. Effects can change level
or tone; generators and synthesizers can produce audio.

## Add and arrange effects

Click **FX** on a strip to show its chain. Use **+** in the chain to add an
effect at that position. Click a slot to edit it, drag to reorder it, or use
its power button to bypass it.

To find an effect in the list, type part of its name, or choose a kind such as
Dynamics to show only those. The arrow keys move through what is shown and
Enter adds the highlighted effect. Escape clears the search, and a second
Escape closes the list.

![The list of effects, showing only Dynamics](effects-picker.webp)

The new effect shows in the chain as a short label, such as **CMP** for a
compressor, above or below **FDR**, the fader.

The fader divides the chain into pre-fader and post-fader processing. Drag an
effect across the fader to change which side processes it.
Red striped slots run before the fader and green solid slots run after it;
stripes keep this distinction from relying on colour alone.

Bypassed effects keep their settings and position. Remove an effect to delete
it from the chain.

The **Enabled** switch at the top of an effect's window bypasses it too.
Right-click it to put it on a [control surface](control-surfaces) or to control
it from MIDI.

## Edit parameters

The effect window shows its parameters and, where available, a response plot.
Click a value to type it. Enter applies the value; Escape cancels.

![A compressor on the Vocal strip, with its plot and meters](effects-compressor.webp)

The meters beside the plot show the level going **in**, the level coming
**out** and the **gain** the effect is taking away. Right-click a parameter's
name to put it on a [control surface](control-surfaces) or control it from
MIDI.

Try this compressor without changing your running mix. The plot maps input
level to output level. Change threshold and ratio to see how it reduces loud
signals.

```livemix
compressor
```

An **expander** quiets signals that fall below a threshold, which helps reduce
background noise between phrases. Its **Gate** switch uses an infinite ratio to
silence quiet passages completely. **Hold** keeps the gate open briefly before
closing, and **Hysteresis** sets how far below the opening threshold the signal
must drop before closing again. Key filters shape what the detector listens to
without filtering the audible output.

## Use another signal as a detector key

Compressors and expanders normally listen to their own input level. Route
another strip to the effect's detector input (often called **sidechaining**) to
let that signal control the processing—for example, making a vocal automatically
lower background music.

Choose the source tap to decide which processing on the key source is included.
The detector is a destination in **Routing**. See [The mixer](mixer) for tap
points.

## Play a synthesizer

1. Connect a keyboard to a MIDI input.
2. Send that input to a bus.
3. Add a synthesizer to the bus's chain.
4. Route the bus to an audio output.

The synthesizer combines its sound with other audio on the bus.

An input channel plays its own notes the same way. Add a synthesizer to the
chain of an input that has MIDI support and audio channels, and it sounds
there with nothing routed in. On an output channel, or on a channel with no
audio channels, a synthesizer stays silent.

Set its waveform, voice count, envelope, filter, tuning and glide in the effect
window. When all voices are occupied, a new note replaces the oldest voice.

## Play with expression

The synthesizer follows a pitch bend wheel, aftertouch and a sustain pedal.

A bend message says how far the wheel has moved, not how many notes that is,
so set **bend range** to the interval your keyboard is marked for. Two
semitones is what most keyboards use. Set it to zero to ignore the wheel.

**Pressure** sets how much aftertouch adds. Pressure only adds, so a keyboard
that sends none sounds the same at any setting; leaning on a key takes the note
the rest of the way to full volume. Keyboards send pressure either for one key
or for all of them, and both work here.

A sustain pedal holds the notes you let go of until you lift it. Keys you are
still holding are unaffected.

**MIDI channel** is normally Omni, which plays everything that reaches the
chain. Set a specific channel to play only that channel, so two synthesizers on
the same input can be played independently. A MIDI panic message on another
channel is ignored as well.

## Route inputs and outputs

An effect can follow its strip's audio width or use its own mono or stereo
setting. Its Routing section maps individual channels.

**In the chain** connects an effect input or output to the host strip.
Enabled outputs are summed into the chain. Other inputs and outputs can be
routed separately.

An output **tap** sends an effect's output to another destination independently
of whether the chain carries it. For example, send a reverb's wet output to a
separate output. Effect outputs appear as sources in Routing and have their
own meters.

## Pitch and frequency shifting

The pitch shifter's **12-TET** and **Hertz** modes shift pitch harmonically,
preserving the spacing between overtones so notes stay musical. **Frequency**
mode adds the same fixed number of hertz to every frequency, which breaks
harmonic ratios and creates metallic or bell-like sounds.

## Chorus and flanger

The chorus and flanger mixes in copies of the signal delayed by a few
milliseconds, slowly varying the delay time. Choose **Chorus** to thicken a
sound with slightly detuned copies, or **Flanger** for the sweeping, jet-like
tone of a comb filter.

**Rate** sets how fast the sweep moves and **depth** how far. **Delay** is the
centre the copies sweep around: a few milliseconds suits a flanger, ten or more
suits a chorus. A chorus can play up to four **voices**; **spread** sets how far
apart their sweeps are. **Phase** offsets the right side's sweep from the
left's, which widens a stereo strip. **Feedback** sends the flanger's copy back
into itself for a stronger, more resonant sweep; negative values give a hollower
sound. **Mix** balances the original against the copies.

## Phaser

The phaser mixes the signal with a copy whose phase is shifted, cutting
moving notches into the sound. More **stages** give more notches and a
stronger effect.

**Center** sets the frequency the sweep moves around, **rate** how fast it
moves and **depth** how far, up to two octaves either side. **Feedback**
deepens the notches and adds resonance; negative values move the resonance.
**Phase** offsets the right side's sweep from the left's, which widens a
stereo strip. **Mix** balances the original against the shifted copy; the
notches are deepest at 50%.

## Saturation

Saturation drives the signal into a curve that rounds off its peaks, adding
warmth, edge or distortion. **Soft clip** rounds the peaks gently, **Tape**
rounds the two halves of the wave differently for a fuller, warmer sound, and
**Hard clip** cuts the peaks off flat for an aggressive edge.

**Drive** sets how hard the signal is pushed into the curve. **Tone** tilts the
result darker or brighter around 1 kHz. **Output gain** brings the level back
down after driving it, and **Mix** blends in the clean signal.

Saturation delays the signal by about half a millisecond, the clean part of the
mix included, so the two stay lined up.

## Stereo width

Stereo width splits a stereo signal into what the two sides share, the
middle, and what sets them apart, the sides. It is offered only on stereo
strips.

**Width** at 100% leaves the image as it is; lower narrows it, and at 0% the
strip is mono. Above 100% the sides are pushed further apart. **Mid gain** and
**side gain** turn either part up or down. **Side low cut** keeps low notes in
the middle, where a bass or kick drum usually belongs, while the rest stays
wide; at its lowest setting it is off. **Balance** turns one side down,
leaving the other at full level.

## Position

Position places a sound somewhere around the listener: ahead or behind, to
either side, above or below, near or far. It works best on headphones. It is
offered only on stereo strips, and the two sides are first combined into one
sound, which is then placed.

**Placement** chooses how you say where the sound is:

- **Position** takes distances in metres from the listener: **forward**,
  **left** and **up**. Use negative values for behind, to the right and below.
- **Angles** takes a **direction** in degrees, 0 straight ahead, positive to
  the left and negative to the right, with 180 behind; a **height** in
  degrees, positive above and negative below; and a **distance** in metres.

Switching between the two keeps the sound where it was and shows the same
place in the other terms. The picture above the controls shows the listener
from above, facing up, with a ring one metre out.

At one metre the sound keeps its level, and twice as far is about 6 dB
quieter. Closer than a metre is not made louder. Anything further than 20
metres is held at 20 metres. A sound to one side reaches the nearer ear a
little earlier and the far ear sounds duller; sounds behind are a little
darker, and sounds above a little brighter. Moving the sound glides smoothly,
so it can be moved while playing.

## Transient shaper

The transient shaper changes how sounds start and how they carry on, however
loud they are. It suits drums and plucked instruments.

**Attack amount** above zero makes the start of each sound punchier; below
zero softens it. **Sustain amount** above zero brings up what rings on after
the start, such as the room around a drum; below zero makes sounds shorter and
drier. **Speed** sets how long the start of a sound is judged over. **Output
gain** sets the level afterwards, and **Mix** blends in the original.

Like a compressor, it can listen to another signal: route a strip to its
key input in **Routing**, and the starts of that signal decide when to
shape this one.

## De-esser

The de-esser turns down harsh "s" and "t" sounds in a voice. It listens to a
band of high frequencies and, when that band gets louder than the
**threshold**, turns it down by up to **range**.

Set **freq** to where the harshness is, usually between 4 and 10 kHz, and
**Q** to how narrow the band is. Switch on **listen** to hear only the band
the de-esser is listening to, which makes it easier to find the right
frequency; switch it off again when you are done. **Band** chooses whether
only the harsh band is turned down, which leaves the rest of the voice alone,
or the whole signal.

The plot and the **gain** meter show how much the de-esser is turning down.
Like a compressor, it can listen to another signal routed to its key input.

## Amplifier

The amplifier turns a signal up or down by a fixed amount and does nothing
else. Use it to bring a quiet source up to a useful level before the rest of
the chain, or to turn one down after an effect that made it louder.

**Gain** sets how much, in dB: above zero turns the signal up, by as much as
24 dB, and below zero turns it down, by as much as 60 dB. At zero it changes
nothing. Moving it changes the level smoothly, so it never clicks. To silence
a strip, use its mute.
