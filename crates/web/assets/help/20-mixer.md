id: mixer
title: The mixer
kind: reference
version: 0.0.0

Each strip controls an input, output, bus, send or DCA. Use its fader for level,
**Mute** to silence it, and **Solo** to listen to selected audio.

Right-click a strip's name for settings, connections and related windows.
Unlock the mixer with the pencil button to add, remove or hide strips.

The **configuration strip** above the strips holds settings worth reaching
from the mixer. It shows a switch for each enabled latency device, the same
switch as under **Devices used for compensation** in Settings > Latency. To hide
the strip, turn off **Configuration strip** in the **View** menu. Each mixer
remembers this on its own. The strip does not appear while there is nothing to
show on it.

## Audio and MIDI

Channels and buses have **None**, **Mono** or **Stereo** audio channels and an
independent **MIDI support** switch. Configure these in the strip's settings.
A strip stays usable while it carries either one, before anything is routed to
it; with no audio channels and MIDI off, its controls are greyed until one is
turned back on.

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

A strip's meter reads where its **Meter tap** setting says, after the fader by
default, so a muted or faded down strip shows nothing. An input, output or bus
strip can tick several taps to show a meter for each, side by side in signal
order with the tap's glyph beneath; the analyzer and controller meters read the
last of them. A send's meter has one tap. To check that something
is still reaching it, open **Input levels** from the windows menu. It lists
every input, bus and output with a meter of what arrives there, before trim,
effects, fader and mute, and says which strips are muted.

## DCAs

Assign strips to a DCA in their settings. A DCA's gain multiplies the assigned
strips' gains without moving their faders. Its mute and solo also apply to
them. Use one to control a group such as all drum channels.

A DCA carries no signal, so it has no meter or effects chain.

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
