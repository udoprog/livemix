id: concepts
title: Concepts and vocabulary
kind: reference
version: 0.0.0

This page is the map. Everything else in this book goes into one of these
ideas in more depth; here they all sit in one place, roughly in the order
they build on each other.

## The signal path

Audio, and sometimes MIDI, moves through livemix in one direction: in,
through whatever processing you have added, and back out.

- A **port** is one place sound enters or leaves livemix: an *input* port is fed
  by something else on the machine, such as a microphone or a browser tab; an
  *output* port feeds something else, such as your speakers or a recording
  program. On screen, a port with its own fader, meter and effects is drawn as a
  **strip** which in the mixer represents a **channel**.
- A **bus** takes several channels and adds them into one signal that can be
  routed to output ports.
- A **send** is what carries one channel's signal to a different channel, the
  level of which can be adjusted during the send. A channel can send to more
  than one channel at once, each at a different levels. This can be used to
  build distinct mixes or sub-mixes. An input port can be sent to a bus or an
  output port, and a bus can be sent to an output.
- An **input** is where livemix receives signal from the audio system. livemix
  must define its own inputs which are then routed from nodes on the audio
  system.
- An **output** is livemix sends a signal. livemix must define its own outputs
  which are then routed to nodes on the audio system.

See [The mixer](mixer) for how these look and behave on screen.

## Shaping a channel

- **Fader**, **mute** and **solo** sit on every strip. The fader sets how
  loud its normal feed is; mute stops its post-fader feed; solo selects its
  audio for listening without changing normal processing, recording or MIDI.
  See [The mixer](mixer) for the listening outputs and source tap points.
- A **plugin** is one effect: a compressor, an equaliser, anything that
  reshapes the signal. The run of plugins on a strip, in the order the
  signal reaches them, is called its **chain**. See [Effects](effects).
- A **DCA** is a fader that carries no signal of its own. It only holds a
  group of strips, and moving it moves all of them together - the way to
  say "all the drums" or "everybody but the announcer" without rewiring
  anything.

## Getting sound in and out

livemix does not invent its own way of talking to a microphone, a speaker or
another application - it uses PipeWire, the audio system your desktop already
runs, and a **graph link** is the standing instruction that tells a channel what
to listen for or where to deliver to. See [livemix and PipeWire](audio-system)
for how that system works, and [Port matching](port-matching) for how one of
those instructions is written.

## Controls that are not faders

A **controller** is a piece of hardware, such as a knob box or a MIDI keyboard.
They can be used to drive livemix's own controls instead of carrying sound
through it. See [MIDI](midi). Anything in livemix that can go either to a
[control surface](control-surfaces) or a controller is known as a
**control**. This includes knobs, faders, buttons, and much more.

## Keeping things

- A **session** remembers window layouts, visible strips and control-surface
  arrangements. It is a saved view rather than a saved mix - mixer values
  belong to the desk itself, and are shared by everyone looking at it.
- A **track** records what a channel is already carrying, and can play it
  back into the desk later, at the same point it was recorded. See
  [Tracks](tracks).

## Talking to another livemix

Two copies of livemix on the same network can be joined, so that one
carries signal to the other the way a cable would. See [Peers](peers).
