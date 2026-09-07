id: mixer
title: The mixer
kind: reference
version: 0.0.0

The mixer window is the desk itself: one strip per channel, one strip per bus,
side by side. A strip's fader, mute and solo work exactly the same whether the
strip is a channel or a bus - a bus is mixed just like anything else feeding it.

An input or output channel has an audio width of **None, Mono or Stereo** and
an independent **MIDI** switch. A bus has the same two, and both can be changed
later. Together they decide which meters appear: an audio bar where there is an
audio width, a yellow MIDI bar where the MIDI switch is on, and neither where
there is nothing. A strip stays fully usable while it carries either of them,
whether or not anything is routed to it yet - setting a strip up is what you do
before the routing exists. A strip set to no audio width with MIDI off carries
nothing at all: its controls stay visible but greyed until one of the two is
turned back on. A channel with audio channels can have audio effects
configured. To turn notes into sound, route
them to a bus hosting a synthesizer; a channel's own effects chain does not
receive MIDI. See [MIDI](midi).

## Sending a channel to more than one place

Every channel starts by feeding one bus, called `main`. A **send** is what
carries a channel to a bus, and a channel can send to several buses at once,
each at its own level - the ordinary way to build a separate monitor mix that
does not have to match the main one.

A bus is itself just another strip: it adds together everything sent to it, runs
the result through its own fader and chain, and hands it on to a **bus output**,
which is where the finished mix actually leaves livemix. Both a send and a bus
output carry a channel map, so a mono channel can land inside a stereo bus, or a
stereo bus can be folded down to a mono output.

## Try it

This is livemix's own routing window, wired to a small desk that only exists on
this page: three channels and two places to send them. Sources run down the
side, destinations across the top, and pressing where they meet makes the
connection.

Nothing here reaches the mixer actually running on this machine, so press
anything you like.

```livemix
routing
```

## Grouping strips: DCAs

A **DCA** is a fader that carries no signal of its own, only the strips assigned
to it. Moving a DCA's fader moves theirs with it, muting it mutes them, and
soloing it solos each of them. It has no meter and no chain of its own, because
nothing actually passes through it - it exists purely to gang several faders
under one control, such as "all the drums" at once.

## Solo

Solo sums the selected audio signals for listening. Normal routing, processing
and recording continue, and MIDI is unchanged. It changes what reaches the
listening outputs, not the mix running underneath.

MIDI-only sources contribute no audio themselves. To hear their instrument,
solo the bus or strip where the synth produces audio.

Press solo on one of the channels below and watch what happens above them. While
anything is soloed, a **Clear solo** button appears in the toolbar and drops
every solo at once; the rest of the time it is not drawn at all, so a solo left
on by accident is easy to spot.

```livemix
solo
```

While anything is soloed, configured **monitor outputs** hear the solo sum and
other audio outputs are quiet. Without monitors, **all normal audio outputs**
hear the solo sum instead. Clearing solo restores their normal feeds.
Only outputs with audio channels count as monitors.

In **Settings > Solo**, choose the source tap, whether a new solo replaces the
previous selection, and the **Listening level**.
The listening level applies in both output arrangements. An output can itself
be soloed: its contribution comes from its normal signal, not from the solo sum
being delivered to it.

## Listening in at different points

Every strip can be metered and analyzed at one of four points along its signal
path: before anything happens to it, before the fader, after the fader, or after
everything, effects included. Solo has its own choice of the same four source
tap points. You hear the actual signal there: a muted Voice can still reveal
its input before the fader, while after the fader you hear its actual muted
signal. Only effects before that tap are included: before the fader is what a
physical desk calls PFL, and after it is AFL. The listening output's own
fader, mute and effects are not applied to the solo sum again; use Listening
level to adjust it.

## What else lives here

- **Graph links** are what ties a channel to something outside livemix
  entirely - a microphone, another application. See
  [Port matching](port-matching).
- **Plugins** are the effects sitting in a strip's chain. See
  [Effects](effects).
- **Sessions** keep window layouts, visible strips and control-surface
  arrangements. Mixer values remain shared by everyone looking at this desk.
- [Control surfaces](control-surfaces) gather selected controls into a grid
  without changing this desk's layout.
