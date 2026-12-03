id: mixer
title: The mixer
kind: reference
version: 0.0.0

The mixer is organized into vertical **strips**, one for each input, output,
bus, send or fader group (DCA). Use a strip's fader to set its volume, **Mute**
to silence it, and **Solo** to isolate selected audio on a monitor output.

Right-click a strip's name to open its settings, connections and related
windows. Unlock the mixer with the pencil button in the mixer's tools row to add, remove
or hide strips.

When quick toggles are available—such as switches for enabled
latency-compensation devices (the same switches as under **Devices used for
compensation** in **Settings > Latency**)—they appear in the **configuration
strip** above the mixer. Hide it from the **View** menu (**Configuration
strip**); each mixer window remembers this setting separately. The bar stays
hidden when there is nothing to show on it.

## Audio and MIDI

Channels and buses can have **None**, **Mono** or **Stereo** audio channels and
an independent **MIDI support** switch, configured in the strip's settings. A
strip stays active as long as it carries either audio or MIDI, even before
anything is connected to it. If both audio channels and MIDI are turned off, its
controls are greyed out until one is re-enabled.

To turn MIDI notes into sound, add a synthesizer to a bus's chain and send the
notes to that bus, or add one to an input channel that has both MIDI support
and audio channels, where it plays the notes that channel takes. Output
channels and channels with no audio channels stay silent. See [MIDI](midi).

## Sends and outputs

The four initial input channels feed the **main** bus, which feeds
**main out**. Additional inputs can send to one or more buses, each at its own
level. Use separate buses for a main mix and a headphone mix.

A **direct out** connects an input straight to an output. A **bus output**
connects a bus to an output. Channel maps let you route individual channels,
duplicate mono to stereo, or sum stereo to mono.

In a strip's menu, **Links in** and **Links out** open Routing.
**Feeds** and **Sends** open mixer views of its sources and destinations.

### Build a headphone mix

A performer often wants a different balance in their headphones than the
audience hears. Give them a bus of their own:

1. Unlock the mixer with the pencil button. Choose **Add** under **Buses** for
   a new bus and **Add** under **Output** for a new output. Name them in their
   settings, for example **Phones mix** and **Phones**.
2. In **Routing**, connect **Vocal** and **Guitar** to **Phones mix**, connect
   **Phones mix** to **Phones**, and connect **Phones** to your headphones.
3. Right-click **Vocal** and choose **Sends**. The view shows one strip per
   destination. A bus strip's fader sets how much of Vocal goes into that bus,
   so you can turn the vocal up in the headphones without changing the main
   mix. The button under each name connects or disconnects that send. The
   strips under **Output** are direct outs; **+** feeds Vocal straight to that
   output.

![The Sends view of Vocal, feeding the main and Phones mix buses](mixer-sends.webp)

## Related windows

A settings window offers the same destinations as the strip's menu, as a row of
square buttons at its top. The row starts with the window's **File** menu; a
small arrow after a name means it opens a menu. Hovering any button says what
it does.

```livemix
related-toolbar
```

### Try routing

Click an intersection to connect a source row to a destination column.
This demo is separate from your running mix.

```livemix
routing
```

## Input levels

A strip's meter reads from the **tap point** (position in its signal chain) set
in **Meter tap**—after the fader by default, so a muted or turned-down strip
shows no movement.

An input, output or bus strip can select several tap points to display multiple
meters side by side in signal order, each marked with its glyph underneath; the
spectrum analyzer and hardware controller meters read the last selected tap. A
send's meter has a single tap.

To check whether audio is reaching a muted or faded-down strip, open **Input
levels** from the windows menu. It shows every input, bus and output with a
meter of the raw incoming signal (before trim, effects, fader and mute) and marks
which strips are muted.

## DCAs

A **DCA** (Digitally Controlled Amplifier) is a group fader for controlling
several strips together, such as all drum channels. Assign strips to a DCA in
their settings. A DCA's gain multiplies the assigned strips' gains without
moving their individual faders, and its mute and solo apply to them too.

A DCA carries no audio itself, so it has no meter or effects chain.

## Solo listening

Solo combines selected audio at the chosen tap point. Normal processing and
recording continue, and MIDI is unchanged.

MIDI-only sources contribute no audio themselves. To hear their instrument,
solo the bus or strip where the synth produces audio.

- Only outputs marked **Monitor** play the solo signal. Other audio outputs
  keep playing the normal mix, so the audience never hears what you solo.
- Without a monitor, solo is not heard at all.
- **Clear solo** in the toolbar restores normal output audio.

To set up a monitor, open an output's settings, for example your headphone
output, and turn on **Monitor** so it reads **Dedicated monitor**.

Try solo on the demo strips. Clear solo appears while a selection is active.

```livemix
solo
```

In **Settings > Solo**, choose the source tap, **Exclusive solo** and
**Listening level**. Exclusive solo clears the previous selection when you
solo another strip. Listening level adjusts the combined solo signal.
**Sum with monitor mix** plays the solo signal on top of the monitor's normal
mix instead of replacing it; **Duck level** sets how far that mix drops while
you listen. **Monitors** lists the outputs that hear solo.

![Settings > Solo, with the Phones output as the monitor](mixer-solo.webp)

An output can also be soloed. It contributes its normal signal, so the
listening mix does not feed back into itself.

## Tap points

Meters, analyzers, routes, recordings and solo can read different points in a
strip's signal path:

```livemix
taps
```

| Tap | Signal included |
| --- | --- |
| Pre-fader | Input before pre-fader effects. |
| Pre-fader + FX | Pre-fader effects included; fader and mute excluded. |
| Post-fader | Fader and mute included; post-fader effects excluded. |
| Post-fader + FX | The complete chain, fader and mute included. |

Solo hears the actual signal at its tap. A pre-fader tap can reveal a muted
input; a post-fader tap carries the actual muted signal. The listening output's
fader, mute and effects are not applied to the solo sum again. Use Listening
level to adjust the result.

## Related tools

- [Port matching](port-matching): restore device connections automatically.
- [Effects](effects): add and route plugins.
- [Control surfaces](control-surfaces): gather controls into a custom grid.

Mixer arrangements belong to a session. Levels and routes are shared across
sessions.
