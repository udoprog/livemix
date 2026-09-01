id: introduction
title: Welcome to livemix
kind: tutorial
version: 0.0.0

livemix is a mixing desk. It sits inside PipeWire, the sound system your
desktop already runs, and gives you real faders, buses and effects for
everything that plays through it.

![The four channels, the main bus, and the output they leave
by](signal-path.svg)

Every desk, including the one already open behind this page, is built from three
things:

- A **channel** is where sound comes in. There are four to start with, named `Ch
  1` to `Ch 4`, each with its own colour, fader, mute and solo.
- A **bus** sums channels together into a mix. All four channels already feed
  the one bus, called `main`.
- An **output** is where a complete mix leaves the deck. `main out` is the one
  everything else on the machine can hear.

Sound flows one way through that: in on a channel, through the bus, out. Most
of what livemix does is a variation on that same idea.

## Plug something in

Nothing is connected to anything yet. To change that, open **Routing** from the
toolbar. Everything currently playing on this machine is listed down the left,
and the four channels are listed across the top. Press the square where a source
and a channel meet, and that source starts arriving on that channel.

## Make changes to the desk itself

Press the pencil on the mixer's titlebar to unlock it. Unlocked, channels, buses
and DCAs can be edited. Lock it again once you are happy, so an accidental press
cannot reshape a mix in progress.

Each strip also has a small menu marked with an ellipsis. That is where its
name, its colours, what it sends to, and where its meter reads from all live -
what a strip *is*, kept apart from how it is being mixed right now.

## Where to go next

- [Concepts](concepts) puts a name to everything above, and to the rest of
  what a desk can do.
- **Settings** covers meters, solo, the graph clock and the address livemix
  listens on.
- [Tracks](tracks) records anything passing through a channel and plays it
  back in at the same point.

Closing this browser tab changes nothing. The desk lives on the machine
running livemix, and this page is only a window looking at it.
