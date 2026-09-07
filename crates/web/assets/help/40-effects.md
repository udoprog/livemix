id: effects
title: Effects
kind: reference
version: 0.0.0

A strip's effects chain processes its signal in order. Effects can change level
or tone; generators and synthesizers can produce audio.

## Add and arrange effects

Use **+** in the chain to add an effect at that position. Click a slot to edit
it, drag to reorder it, or use its power button to bypass it.

The fader divides the chain into pre-fader and post-fader processing. Drag an
effect across the fader to change which side processes it.

Bypassed effects keep their settings and position. Remove an effect to delete
it from the chain.

## Edit parameters

The effect window shows its parameters and, where available, a response plot.
Click a value to type it. Enter applies the value; Escape cancels.

Try this compressor without changing your running mix. The plot maps input
level to output level. Change threshold and ratio to see how it reduces loud
signals.

```livemix
compressor
```

An expander's **Gate** switch uses an infinite ratio. **Hold** delays closing;
**Hysteresis** sets how far below the opening threshold the signal must fall
before it closes. Key filters change the detector signal without filtering
the audible output.

## Use another signal as a detector key

Compressors and expanders normally detect their own input level.
Route another strip to the effect's detector input to make that signal control
the processing. For example, a vocal can reduce the level of background music.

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

The pitch shifter's **12-TET** and **Hertz** modes shift harmonically, preserving
the ratios between partials. **Frequency** adds the same frequency offset to
every partial and can produce inharmonic sounds.
