id: mixer
title: The mixer
kind: reference
version: 0.0.0

## What there is

**Ports** are where audio enters and leaves livemix. An input port is fed by
something in the PipeWire graph; an output port feeds something. Each is mono or
stereo, carries a fader, a meter, an analyzer tap and a chain of effects.

A port carries **audio or MIDI**, chosen when it is made and not afterwards: what
a port carries decides what is negotiated on it, and changing that under a
running graph would take every route through it along. A MIDI strip has no fader,
no trim and no effects, because none of those mean anything to a message. See
[MIDI](midi).

**Buses** are mixes. Sources are summed at the bus's own channel width, run
through one master strip (pre-chain, then fader and balance, then post-chain),
and the finished signal is handed to each of its destinations. A bus is a mix
and not a matrix of crosspoints: everything feeding it is summed once.

A **bus input link** is a *send*: one source feeding one bus, with its own level.
A **bus output link** delivers the finished bus to a port. Both sides carry a
channel map, so a mono source can be placed in a stereo bus and a stereo bus can
be folded down to a mono output.

**DCAs** are faders that carry no signal, only the strips assigned to them.
A DCA's gain multiplies theirs, its mute is theirs, and soloing it is the same
as soloing each of them. Nothing passes through a DCA, so it has no channel
layout, no meter and no effects, and it is the only way faders are ganged.

**Graph links** are what livemix is connected to outside itself: a port of ours,
and a rule saying which PipeWire ports it should be linked to. See
[Port matching](port-matching).

**Plugins** are the effects in a chain. Each sits before or after the fader of
the port or bus it belongs to, and the chain is one run in signal order across
both sides.

**Sessions** are saved views. A session holds which windows are open and which
strips are on show; everything else in the model is shared by everyone connected
regardless of which session they are looking through.

## Try the routing matrix

This is livemix's own routing window, on a desk that only exists on this page:
three channels, and two outputs to send them to. Sources run down the side and
destinations across the top; a cell where they meet is one press.

Nothing here reaches the mixer you are running, so press whatever you like.

```livemix
routing
```

## Solo

Solo answers one question (where do I hear it) in one of two ways, never both
at once, and the setting is one global choice rather than one per strip.

**Cue** is a cue bus. A soloed strip goes on feeding everything it normally
feeds, and a copy of it is summed into the cue; every output port flagged as a
*monitor* carries that instead of what is normally routed into it. The mix
itself does not move.

**In place** pulls down everything that was not soloed, in the mix itself. It is
the answer for a desk with one pair of speakers and nowhere to put a monitor.

The default, **auto**, is cue when anything is flagged as a monitor and in place
otherwise, so that solo does something whichever way the machine is set up.

**Solo safe** is the one per-strip part of solo: it exempts a strip from an
in-place solo and puts it in the cue whenever anything is soloed, because a
channel auditioned without its reverb return is not what that channel sounds
like.

## Meters and taps

Every strip can be metered and analyzed at one of four points around its chain:
before everything, before or after the fader, or after everything. The same
choice decides where a soloed strip is tapped, so pre-fader solo is PFL and
post-fader solo is AFL, as on a physical desk.
