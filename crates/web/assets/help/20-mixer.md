id: mixer
title: The mixer
kind: reference
version: 0.0.0

## What a desk is made of

**Ports** are where audio enters and leaves livemix. An input port is fed by
something else on the machine; an output port feeds something else. Each is mono
or stereo and has a fader, a meter, an analyzer tap and a chain of effects.

A port carries either **audio or MIDI**, chosen when you make it and not
afterwards. What a port carries decides what gets negotiated on it, and changing
that under a running graph would drag every route through it along. A MIDI strip
has no fader, trim or effects, since none of those mean anything to a message.
See [MIDI](midi).

**Buses** are mixes. Everything feeding a bus is added together at the bus's own
channel width, run through one master strip, and handed to each destination. A
bus is a mix, not a grid of crosspoints: everything feeding it is summed once.

A **send** is one source feeding one bus, with its own level. A **bus output**
delivers the finished bus to a port. Both carry a channel map, so you can place
a mono source in a stereo bus or fold a stereo bus down to a mono output.

**DCAs** are faders that carry no signal, only the strips assigned to them. A
DCA's gain multiplies theirs, its mute mutes them, and soloing it solos each of
them. Nothing passes through a DCA, so it has no channel layout, meter or
effects. It is the only way to gang faders.

**Graph links** are what livemix is connected to outside itself. See
[Port matching](port-matching).

**Plugins** are the effects in a chain, each sitting before or after the fader
of the port or bus it belongs to. See [Effects](effects).

**Sessions** are saved views: which windows are open and which strips are on
show. Everything else is shared by everyone connected, whichever session they
look through.

## Try the routing matrix

This is livemix's own routing window, on a desk that only exists on this page:
three channels and two outputs to send them to. Sources run down the side,
destinations across the top, and a cell where they meet is one press.

Nothing here reaches the mixer you are running, so press whatever you like.

```livemix
routing
```

## Solo

Solo answers one question, which is *where do I hear it*. livemix answers it one
of two ways, never both, and you pick which for the whole desk rather than per
strip.

Press solo on one of these channels and watch above them: while anything is
soloed, a **Clear solo** button sits in the toolbar and drops every solo at
once. It is not there at any other time, which is how you can tell at a glance
that you left one on.

```livemix
solo
```

**Cue** uses a separate cue bus. A soloed strip goes on feeding everything it
normally feeds, and a copy is added to the cue. Every output port marked as a
*monitor* then carries the cue instead of what is normally routed to it. The mix
itself does not move.

**In place** pulls down everything that is not soloed, in the mix itself. It is
the answer for a desk with one pair of speakers and nowhere to put a monitor.

**Auto**, the default, means cue if anything is marked as a monitor and in place
otherwise, so solo does something useful either way.

**Solo safe** is the one per-strip part of solo. It exempts a strip from an
in-place solo and puts it in the cue whenever anything is soloed. You want it on
a reverb return, because a channel auditioned without its reverb is not what
that channel sounds like.

## Meters and taps

Every strip can be metered and analyzed at one of four points along its chain:
before everything, before the fader, after the fader, or after everything.

That same choice decides where a soloed strip is tapped, so a pre-fader solo is
PFL and a post-fader solo is AFL, exactly as on a physical desk.
