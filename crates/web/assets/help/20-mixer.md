id: mixer
title: The mixer
kind: reference
version: 0.0.0

The mixer window is the desk itself: one strip per channel, one strip per bus,
side by side. A strip's fader, mute and solo work exactly the same whether the
strip is a channel or a bus - a bus is mixed just like anything else feeding it.

An input or output channel has an audio width of **None, Mono or Stereo** and
an independent **MIDI** switch. Both can be changed later. The connected signal
determines which meters appear and whether audio controls can be used; controls
that have no audio to act on stay visible but greyed. A channel with audio
channels can have audio effects configured. To turn notes into sound, route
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

Solo answers one question: where can a signal be heard. livemix answers it one
of two ways, never both at once, and the choice is made for the whole desk
rather than per strip.

Press solo on one of the channels below and watch what happens above them. While
anything is soloed, a **Clear solo** button appears in the toolbar and drops
every solo at once; the rest of the time it is not drawn at all, so a solo left
on by accident is easy to spot.

```livemix
solo
```

- **Cue** leaves the mix itself untouched. A soloed channel goes on feeding
  everything it normally feeds, and a copy is added to a separate cue mix. Any
  output port marked as a *monitor* carries that cue instead of its usual feed.
- **In place** pulls down everything that is not soloed, inside the mix itself.
  It suits a desk with one pair of speakers and nowhere to send a separate
  monitor mix.
- **Auto**, the default, picks cue where anything is marked as a monitor, and in
  place otherwise.

## Listening in at different points

Every strip can be metered and analyzed at one of four points along its signal
path: before anything happens to it, before the fader, after the fader, or after
everything, effects included. The same choice decides where a soloed strip is
picked up, so a solo taken before the fader is what a physical desk calls PFL,
and one taken after is AFL.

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
