id: introduction
title: Welcome to livemix
kind: tutorial
version: 0.0.0

livemix is a mixing desk for PipeWire, the sound system the desktop already
uses. Audio arrives from applications and devices, passes through the desk, and
goes back out.

![The four channels, the main bus, and the output they leave by](signal-path.svg)

A desk is made of three things, and a new one has all three already:

- A **channel** is where sound arrives. There are four to start with, `Ch 1` to
  `Ch 4`, each with a colour, a fader, a mute and a solo.
- A **bus** adds channels together into one mix. Every channel already feeds the
  bus called `main`.
- An **output** is where a finished mix leaves. `main out` is the one the rest
  of the machine can hear.

## Connect something

Nothing is wired to the outside world yet. Open the **Graph** window from the
toolbar. Sources are listed down the left and destinations across the top, and
pressing the cell where two meet connects them. Anything playing on this machine
can be patched into a channel there.

## Change the desk

Press the pencil on the mixer's titlebar to unlock it. Unlocked, channels, buses
and DCAs can be added, renamed, and shown or hidden. Lock it again during a mix,
when only the faders matter.

The three-dot **menu** button on a strip holds what that strip *is*, as opposed
to how it is being mixed: its name, its colours, where it sends, what feeds it,
and where its meter reads from.

## Where to go next

- The **toolbar** opens every window livemix has.
- **Settings** covers meters, solo, the graph clock and the address livemix
  listens on.
- **Tracks** records any point on any strip and plays it back in at the same
  point.

Closing the browser changes nothing. The desk lives in the server, and this page
is a window onto it.
